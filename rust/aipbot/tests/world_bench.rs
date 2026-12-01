//! World-store benchmarks and memory (docs/proposed/bot-rust/world.md "Measurements"). Ignored by default:
//!   scripts/bot/test.sh --release --test world_bench -- --ignored --nocapture --test-threads 1
//! The column is the fixture's terrain column (0, 0) (scripts/bot/world_fixtures.js `terrain`), the same one `--mem` measures in JS.

use aipbot::world::{decode, Dim, Widths, World};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const DIM: Dim = Dim {
    min_y: -64,
    height: 384,
    widths: Widths {
        state_bits: 15,
        biome_bits: 7,
    },
};

/// The first map_chunk body of the fixture (the terrain column).
fn terrain_body() -> Vec<u8> {
    let p = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/world-1.21.1.bin.gz"
    );
    let raw = aipbot::zlib::gunzip(&std::fs::read(p).unwrap()).unwrap();
    let mut o = 0;
    while o < raw.len() {
        let tag = raw[o];
        let n = u32::from_le_bytes(raw[o + 1..o + 5].try_into().unwrap()) as usize;
        let b = &raw[o + 5..o + 5 + n];
        if tag == 1 && &b[1..1 + b[0] as usize] == b"map_chunk" {
            return b[1 + b[0] as usize..].to_vec();
        }
        o += 5 + n;
    }
    panic!("no map_chunk");
}

fn at(body: &[u8], cx: i32, cz: i32) -> Vec<u8> {
    let mut b = body.to_vec();
    b[0..4].copy_from_slice(&cx.to_be_bytes());
    b[4..8].copy_from_slice(&cz.to_be_bytes());
    b
}

fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1).and_then(|v| v.parse().ok()))
        })
        .unwrap_or(0)
}

// 9 terrain columns, the box CORE-RUST-v1 section 5 read: 48 x 192 x 48 = 442 368 cells per pass
fn site() -> World {
    let w = World::new(DIM);
    let body = terrain_body();
    for cx in 0..3 {
        for cz in 0..3 {
            w.map_chunk(1, &at(&body, cx, cz)).unwrap();
        }
    }
    w
}

fn pass(w: &World) -> u64 {
    let mut s = w.snapshot();
    let mut sum = 0u64;
    for y in -64..128 {
        for z in 0..48 {
            for x in 0..48 {
                sum += s.state(x, y, z).unwrap_or(0) as u64;
            }
        }
    }
    sum
}

const CELLS: u64 = 48 * 192 * 48;

fn threads(w: &Arc<World>, n: usize, dur: Duration, writer: bool) -> f64 {
    let stop = Arc::new(AtomicBool::new(false));
    let wr = writer.then(|| {
        let (w, stop) = (w.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut k = 0u32;
            while !stop.load(Ordering::Relaxed) {
                k = k.wrapping_mul(1_103_515_245).wrapping_add(12345);
                w.set(
                    1,
                    (k % 48) as i32,
                    ((k >> 8) % 192) as i32 - 64,
                    ((k >> 16) % 48) as i32,
                    k % 200,
                );
                std::thread::sleep(Duration::from_micros(50));
            }
        })
    });
    let t0 = Instant::now();
    let hs: Vec<_> = (0..n)
        .map(|_| {
            let (w, stop) = (w.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut passes = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    std::hint::black_box(pass(&w));
                    passes += 1;
                }
                passes
            })
        })
        .collect();
    std::thread::sleep(dur);
    stop.store(true, Ordering::Relaxed);
    let total: u64 = hs.into_iter().map(|h| h.join().unwrap_or(0)).sum();
    let el = t0.elapsed().as_secs_f64();
    if let Some(h) = wr {
        let _ = h.join();
    }
    (total * CELLS) as f64 / el / 1e6
}

#[test]
#[ignore]
fn bench_reads() {
    let w = site();
    // single thread, a new snapshot per pass (one search)
    let reps = 40;
    let t = Instant::now();
    for _ in 0..reps {
        std::hint::black_box(pass(&w));
    }
    let snap = (reps * CELLS) as f64 / t.elapsed().as_secs_f64() / 1e6;
    // one snapshot kept for all passes (the per-column fetch amortised away)
    let t = Instant::now();
    let mut s = w.snapshot();
    let mut sum = 0u64;
    for _ in 0..reps {
        for y in -64..128 {
            for z in 0..48 {
                for x in 0..48 {
                    sum += s.state(x, y, z).unwrap_or(0) as u64;
                }
            }
        }
    }
    std::hint::black_box(sum);
    let kept = (reps * CELLS) as f64 / t.elapsed().as_secs_f64() / 1e6;
    // the direct reader (two read locks per cell)
    let t = Instant::now();
    let mut sum = 0u64;
    for _ in 0..4 {
        for y in -64..128 {
            for z in 0..48 {
                for x in 0..48 {
                    sum += w.state(x, y, z).unwrap_or(0) as u64;
                }
            }
        }
    }
    std::hint::black_box(sum);
    let direct = (4 * CELLS) as f64 / t.elapsed().as_secs_f64() / 1e6;
    eprintln!("1 thread: snapshot per pass {snap:.1} M reads/s, one snapshot {kept:.1} M/s, direct {direct:.1} M/s");
    let w = Arc::new(w);
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    for n in [1, 8, 50] {
        let r = threads(&w, n, Duration::from_secs(3), false);
        let rw = threads(&w, n, Duration::from_secs(3), true);
        eprintln!(
            "{n} reader threads ({cpus} cpus): {r:.1} M reads/s total ({:.1} per thread); with a writer (1 update / 50 us): {rw:.1} M/s",
            r / n as f64
        );
    }
    // direct reader under contention
    let stop = Arc::new(AtomicBool::new(false));
    let t0 = Instant::now();
    let hs: Vec<_> = (0..8)
        .map(|_| {
            let (w, stop) = (w.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut n = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    for x in 0..48 {
                        std::hint::black_box(w.state(x, 64, 7));
                    }
                    n += 48;
                }
                n
            })
        })
        .collect();
    std::thread::sleep(Duration::from_secs(2));
    stop.store(true, Ordering::Relaxed);
    let n: u64 = hs.into_iter().map(|h| h.join().unwrap_or(0)).sum();
    eprintln!(
        "8 threads, direct reader: {:.1} M reads/s total",
        n as f64 / t0.elapsed().as_secs_f64() / 1e6
    );
}

#[test]
#[ignore]
fn bench_memory() {
    let body = terrain_body();
    // one column
    let w = World::new(DIM);
    w.map_chunk(1, &body).unwrap();
    let one = w.bytes();
    let t = Instant::now();
    for k in 0..200 {
        w.map_chunk(1, &at(&body, k, 0)).unwrap();
    }
    let load_ms = t.elapsed().as_secs_f64() * 1000.0 / 200.0;
    eprintln!("terrain column: {one} bytes in the store; decode + load {load_ms:.3} ms per column");

    // bots at one site, view distance 10 (21 x 21 columns each), spread over 64 blocks
    for bots in [1u32, 8, 50] {
        let r0 = rss_kb();
        let w = World::new(DIM);
        let mut per_bot = 0usize;
        for b in 0..bots {
            let (bx, bz) = ((b % 5) as i32, (b / 5 % 5) as i32);
            for dx in -10..=10 {
                for dz in -10..=10 {
                    w.map_chunk(b, &at(&body, bx + dx, bz + dz)).unwrap();
                    per_bot += 1;
                }
            }
        }
        let bytes = w.bytes();
        let r1 = rss_kb();
        let c = w.counts();
        eprintln!(
            "{bots} bots: {} columns shared, {:.1} MB in the store (RSS +{:.1} MB), {} bot-columns ({:.1} MB as one copy per bot at {one} B); chunks shadowed {}",
            w.columns(),
            bytes as f64 / 1e6,
            (r1.saturating_sub(r0)) as f64 / 1e3,
            per_bot,
            (per_bot * one) as f64 / 1e6,
            c.chunks_shadowed
        );
        drop(w);
    }

    // a second tracker whose chunk differs in one section: its log keeps that section only
    let w = World::new(DIM);
    w.map_chunk(1, &body).unwrap();
    let before = w.bytes();
    let m = decode::map_chunk(&body).unwrap();
    let mut d = decode::column(m.data, w.sections(), DIM.widths).unwrap();
    d.states[10].set(0, 1, 15);
    w.load(2, 0, 0, d, vec![]);
    eprintln!(
        "a differing chunk from a second tracker: log +{} bytes",
        w.bytes() - before
    );
}

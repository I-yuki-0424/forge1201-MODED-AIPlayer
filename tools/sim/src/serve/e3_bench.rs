//! Unit E3 (TASK-20261206-093): the per-tick cost of the server on the cached CI world (AIPBOT_SIM_WORLD, the seed's directory with region/
//! and meta.json; skipped without it). Ignored tests, one `BENCH serve <case> ...` line per case (docs/proposed/efficiency/unit-E3.md):
//!   DIRTY=1 scripts/pc/rust.sh run 'cd tools/sim && cargo +1.99.1 test --release -q e3_bench -- --ignored --nocapture --test-threads 1'
//! E3_TICKS overrides the ticks of every case (0 = setup only: the instruction count of a case minus its E3_TICKS=0 run is the ticks' share).
use super::tests::{cmd, put, q};
use super::*;

fn world() -> Option<String> { std::env::var("AIPBOT_SIM_WORLD").ok().filter(|w| std::path::Path::new(&format!("{}/region", w)).exists()) }
/// E3_PLAYERS: the player counts of the idle and spawning cases (default 1,50).
fn counts() -> Vec<usize> { std::env::var("E3_PLAYERS").ok().map(|v| v.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or_else(|| vec![1, 50]) }
fn ticks(n: usize) -> usize { std::env::var("E3_TICKS").ok().and_then(|v| v.parse().ok()).unwrap_or(n) }

/// The world as the bot host opens it (host/sim.rs: spawn (0, 77, 0) -> centre chunk (0, 0), r 16), and the time it took.
fn open_ci(w: &str) -> (Server, f64) {
    let d = Rc::new(Data::parse(DATA_1211).unwrap());
    let t = std::time::Instant::now();
    let s = open(d, &format!("{}/region", w), "", 0, 0, 16).unwrap();
    (s, t.elapsed().as_secs_f64() * 1e3)
}

/// `n` players joined and put on the ground in a grid 3 blocks apart around the spawn.
fn join(s: &mut Server, n: usize) {
    for i in 0..n {
        let p = format!("B{}", i);
        q(s, &format!(r#"{{"op":"join","p":"{}"}}"#, p));
        q(s, &format!(r#"{{"op":"confirm","p":"{}","tp":1}}"#, p));
        let (x, z) = ((i % 8) as i32 * 3 - 12, (i / 8) as i32 * 3 - 9);
        let y = s.top(x, z) as f64;
        let pi = s.players.len() - 1;
        put(s, pi, x as f64 + 0.5, y, z as f64 + 0.5);
    }
}

/// `n` ticks through the request path the front end uses (`{"op":"tick"}`, answers built); BENCH line with the wall time per tick.
fn run(s: &mut Server, case: &str, n: usize) {
    let tick = json::parse(r#"{"op":"tick"}"#).unwrap();
    let t = std::time::Instant::now();
    let mut out = 0usize;
    // E3_DIGEST=1: an FNV-1a digest of every answer's JSON (the same answers before and after a change; costs time, so off by default)
    let dig = std::env::var("E3_DIGEST").is_ok_and(|v| v == "1");
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for _ in 0..n {
        let a = s.handle(&tick); out += a.get("out").arr().len() + a.get("changes").arr().len();
        if dig { for b in a.dump().bytes() { h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3); } }
    }
    let us = t.elapsed().as_secs_f64() * 1e6 / n.max(1) as f64;
    println!("BENCH serve {} ticks={} us_per_tick={:.1} packets={} mobs={}{}", case, n, us, out, s.ents.count(), if dig { format!(" digest={:016x}", h) } else { String::new() });
}

#[test]
#[ignore]
fn e3_bench_idle() {
    let Some(w) = world() else { eprintln!("AIPBOT_SIM_WORLD not set: skipped"); return };
    for n in counts() {
        let (mut s, ms) = open_ci(&w);
        cmd(&mut s, "gamerule doMobSpawning false");
        join(&mut s, n);
        let t = std::time::Instant::now();
        q(&mut s, r#"{"op":"tick"}"#);
        if n == 1 { println!("BENCH serve open ms={:.1} first_tick_ms={:.1} chunks={}", ms, t.elapsed().as_secs_f64() * 1e3, s.s.tile.chunks.iter().filter(|c| c.is_some()).count()); }
        for _ in 0..19 { q(&mut s, r#"{"op":"tick"}"#); }
        run(&mut s, &format!("idle players={}", n), ticks(400));
    }
}

#[test]
#[ignore]
fn e3_bench_spawning() {
    let Some(w) = world() else { eprintln!("AIPBOT_SIM_WORLD not set: skipped"); return };
    for n in counts() {
        let (mut s, _) = open_ci(&w);
        cmd(&mut s, "difficulty normal");
        cmd(&mut s, "time set 13000");
        join(&mut s, n);
        run(&mut s, &format!("spawning players={}", n), ticks(2000));
    }
}

/// A redstone clock (two observers facing each other) driving a wire line and lamps, a chest emptied through 16 hoppers into a chest, and
/// water poured into a glass box, built in the air above the spawn; one player next to it.
#[test]
#[ignore]
fn e3_bench_machines() {
    let Some(w) = world() else { eprintln!("AIPBOT_SIM_WORLD not set: skipped"); return };
    let (mut s, _) = open_ci(&w);
    cmd(&mut s, "gamerule doMobSpawning false");
    join(&mut s, 1);
    let y = 140;
    cmd(&mut s, &format!("fill -20 {} -20 20 {} 20 minecraft:stone", y - 1, y - 1));
    // clock: observers face each other, a wire line east of them with lamps beside it
    cmd(&mut s, &format!("setblock 0 {} 0 minecraft:observer[facing=east]", y));
    cmd(&mut s, &format!("setblock 1 {} 0 minecraft:observer[facing=west]", y));
    for x in 2..14 { cmd(&mut s, &format!("setblock {} {} 0 minecraft:redstone_wire", x, y)); cmd(&mut s, &format!("setblock {} {} 1 minecraft:redstone_lamp", x, y)); }
    cmd(&mut s, &format!("setblock -1 {} 0 minecraft:stone", y));
    cmd(&mut s, &format!("setblock -1 {} 0 minecraft:air", y));
    // hoppers: chest -> 16 hoppers east -> chest
    cmd(&mut s, &format!("setblock -2 {} 5 minecraft:chest", y + 1));
    for i in 0..27 { cmd(&mut s, &format!("item replace block -2 {} 5 container.{} with minecraft:cobblestone 64", y + 1, i)); }
    for x in -2..14 { cmd(&mut s, &format!("setblock {} {} 5 minecraft:hopper[facing=east]", x, y)); }
    cmd(&mut s, &format!("setblock 14 {} 5 minecraft:chest", y));
    // water: a glass ring 9 x 9 at x -18..-10, two sources poured on top of a stair of stone
    for i in 0..9 { for (dx, dz) in [(i, 0), (i, 8), (0, i), (8, i)] { cmd(&mut s, &format!("setblock {} {} {} minecraft:glass", -18 + dx, y, -18 + dz)); } }
    for i in 0..4 { cmd(&mut s, &format!("setblock {} {} -14 minecraft:stone", -16 + i, y + i)); }
    cmd(&mut s, &format!("setblock -13 {} -14 minecraft:water", y + 4));
    cmd(&mut s, &format!("setblock -12 {} -12 minecraft:lava", y + 1));
    put(&mut s, 0, 0.5, y as f64, 3.5);
    run(&mut s, "machines", ticks(1200));
}

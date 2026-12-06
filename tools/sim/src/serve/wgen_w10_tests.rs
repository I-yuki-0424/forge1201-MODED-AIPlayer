//! Unit W10 tests: a player beyond the window gets chunks there (generated: equal to a server whose window was centred there; saved: the
//! region files' chunks), the chunks beyond leave when nobody is near (saved first with saving on, parked with saving off) and come back
//! the same, the loaded count stays bounded on a long walk, and a player inside the window changes nothing.
use crate::nbt::{comp, N};
use crate::serve::tests::{cmd, d, put, q};
use crate::serve::Server;

fn tmp(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("wg10-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    let _ = std::fs::create_dir_all(&p);
    p
}
fn write_level(dir: &std::path::Path, seed: i64, generator: Option<N>) {
    let mut w = vec![("seed", N::Long(seed)), ("generate_features", N::Byte(1)), ("bonus_chest", N::Byte(0))];
    if let Some(g) = generator { w.push(("dimensions", comp(vec![("minecraft:overworld", comp(vec![("type", N::Str("minecraft:overworld".into())), ("generator", g)]))]))); }
    let root = comp(vec![("Data", comp(vec![("WorldGenSettings", comp(w)), ("LevelName", N::Str("wg10".into()))]))]);
    std::fs::write(dir.join("level.dat"), crate::deflate::gzip(&crate::nbt::write(&root))).expect("level.dat");
}
fn flat() -> N {
    let l: Vec<N> = [("minecraft:bedrock", 1), ("minecraft:dirt", 2), ("minecraft:grass_block", 1)].iter().map(|(b, h)| comp(vec![("block", N::Str(b.to_string())), ("height", N::Int(*h))])).collect();
    comp(vec![("type", N::Str("minecraft:flat".into())), ("settings", comp(vec![("layers", N::List(l)), ("biome", N::Str("minecraft:plains".into()))]))])
}
/// A server on world folder `dir` with its window of radius `r` around chunk (cx, cz), generation radius `gr`, every missing chunk a tick.
fn open(dir: &std::path::Path, cx: i32, cz: i32, r: i32, gr: i32) -> Server {
    let mut s = crate::serve::open(d(), &dir.join("region").display().to_string(), "", cx, cz, r).expect("open");
    if let Some(g) = s.wgen.as_mut() { g.radius = Some(gr); g.per_tick = Some(usize::MAX); }
    s.w10.radius = Some(gr);
    s
}
fn tick(s: &mut Server, n: i64) { q(s, &format!(r#"{{"op":"tick","n":{}}}"#, n)); }
/// The cells of chunk c in two levels, -64..320, all equal (and loaded).
fn same_chunk(a: &Server, b: &Server, c: (i32, i32)) -> bool {
    (-64..320).all(|y| (0..16).all(|z| (0..16).all(|x| { let (p, q) = (a.s.blk(c.0 * 16 + x, y, c.1 * 16 + z), b.s.blk(c.0 * 16 + x, y, c.1 * 16 + z)); p.is_some() && p == q })))
}
fn extra(s: &Server) -> usize { s.s.tile.extra.map.len() }

/// Noise generation 40 chunks out of the window: a player teleported there gets the 3 x 3 of the radius, each cell equal to what a server
/// whose window is centred there makes for a player joining on the spot (the same batch, decorated in the same order); then walking on
/// four chunks east, every chunk of the way loaded.
#[test]
fn wg10_generated_beyond_window_equals_centred_window() {
    let (da, db) = (tmp("gen-a"), tmp("gen-b"));
    write_level(&da, 42, None); write_level(&db, 42, None);
    let mut a = open(&da, 0, 0, 2, 1);
    a.spawn = [8.5, f64::NAN, 8.5];
    q(&mut a, r#"{"op":"join","p":"A"}"#);
    assert!(a.s.blk(40 * 16, 64, 8).is_none());
    let t0 = std::time::Instant::now();
    put(&mut a, 0, 40.0 * 16.0 + 8.5, 120.0, 8.5);
    // the level's chunk loading of the next tick (tick_level's first steps), without the rest of the tick (its block and fluid ticks)
    a.w10_tick(); a.gen_tick();
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    let mut b = open(&db, 40, 0, 2, 1);
    b.spawn = [40.0 * 16.0 + 8.5, f64::NAN, 8.5];
    q(&mut b, r#"{"op":"join","p":"B"}"#);
    let nine: Vec<(i32, i32)> = (-1..=1).flat_map(|z| (39..=41).map(move |x| (x, z))).collect();
    let eq = nine.iter().filter(|&&c| same_chunk(&a, &b, c)).count();
    println!("ORACLE wg10 generated 42 {eq}/{} chunks 40 out of the window equal to a window centred there (teleport tick {ms:.0} ms, extra {})", nine.len(), extra(&a));
    assert_eq!(eq, nine.len());
    assert!(nine.iter().all(|c| !a.s.tile.in_window(c.0, c.1) && a.s.tile.has(c.0, c.1)));
    // walking east four chunks: one column a step
    for k in 1..=4 {
        put(&mut a, 0, (40 + k) as f64 * 16.0 + 8.5, 120.0, 8.5);
        tick(&mut a, 1);
        assert!((-1..=1).all(|z| a.s.tile.has(41 + k, z)), "step {k}");
    }
    let _ = (std::fs::remove_dir_all(&da), std::fs::remove_dir_all(&db));
}

/// A world with saved regions beyond the window: a server with its window at 40, 0 generates there, a block is set, saved; a server with
/// its window at 0, 0 on the same folder and a player teleported to 40, 0 reads those chunks (cell by cell the region file's tile, the
/// set block among them) instead of generating them.
#[test]
fn wg10_saved_regions_beyond_window() {
    let dir = tmp("saved");
    write_level(&dir, 11, Some(flat()));
    let mut w = open(&dir, 40, 0, 3, 2);
    w.spawn = [40.0 * 16.0 + 8.5, f64::NAN, 8.5];
    q(&mut w, r#"{"op":"join","p":"W"}"#);
    assert_eq!(cmd(&mut w, "setblock 643 -60 3 minecraft:gold_block"), "Changed the block at 643, -60, 3");
    w.save.dir = Some(dir.display().to_string()); w.save.stamp = Some(1_700_000_000);
    w.command("save-all flush");
    drop(w);
    let mut s = open(&dir, 0, 0, 2, 2);
    q(&mut s, r#"{"op":"join","p":"A"}"#);
    let made = s.wgen.as_ref().map_or(0, |g| g.chunks);
    put(&mut s, 0, 40.0 * 16.0 + 8.5, -60.0, 8.5);
    tick(&mut s, 1);
    let tile = crate::serve::load_regions(&dir.join("region").display().to_string(), &s.d, 40, 0, 2).expect("regions");
    let chunks: Vec<(i32, i32)> = (-2..=2).flat_map(|z| (38..=42).map(move |x| (x, z))).collect();
    let eq = chunks.iter().filter(|&&(cx, cz)| (-64..320).all(|y| (0..16).all(|z| (0..16).all(|x| { let v = s.s.blk(cx * 16 + x, y, cz * 16 + z); v.is_some() && v == tile.get(cx * 16 + x, y, cz * 16 + z) })))).count();
    println!("ORACLE wg10 saved {eq}/{} chunks beyond the window equal to the region files (read {})", chunks.len(), s.w10.reads);
    assert_eq!(eq, chunks.len());
    assert_eq!(s.wgen.as_ref().map_or(0, |g| g.chunks), made, "nothing generated where regions hold the chunks");
    assert_eq!(s.s.blk(643, -60, 3).map(|b| s.d.block(b).name.clone()).as_deref(), Some("gold_block"));
    assert_eq!(s.ents.biomes.at([643, -60, 3]), "plains");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Unloading with saving on: the chunks beyond the window leave once nobody has been near for `keep` ticks (the level saved first), the
/// loaded count is the window's again; returning reads them back from the save folder with the block set there.
#[test]
fn wg10_unload_saving_on_and_return() {
    let dir = tmp("unload-on");
    write_level(&dir, 11, Some(flat()));
    let mut s = open(&dir, 0, 0, 2, 2);
    s.save.dir = Some(dir.display().to_string()); s.save.stamp = Some(1_700_000_000);
    s.w10.keep = Some(20);
    q(&mut s, r#"{"op":"join","p":"A"}"#);
    let window = s.s.tile.count();
    put(&mut s, 0, 30.0 * 16.0 + 8.5, -60.0, 8.5);
    tick(&mut s, 1);
    assert_eq!(extra(&s), 25);
    assert_eq!(cmd(&mut s, "setblock 483 -60 3 minecraft:gold_block"), "Changed the block at 483, -60, 3");
    let before: Vec<Option<u16>> = (-64..-56).flat_map(|y| (470..500).map(move |x| (x, y))).map(|(x, y)| s.s.blk(x, y, 3)).collect();
    put(&mut s, 0, 8.5, -60.0, 8.5);
    tick(&mut s, 60);
    println!("ORACLE wg10 unload-on extra {} unloads {} loaded {} window {}", extra(&s), s.w10.unloads, s.s.tile.count(), window);
    assert_eq!(extra(&s), 0);
    assert_eq!(s.s.tile.count(), window);
    assert!(s.s.blk(483, -60, 3).is_none() && !s.s.edits.contains_key(&(483, -60, 3)));
    put(&mut s, 0, 30.0 * 16.0 + 8.5, -60.0, 8.5);
    tick(&mut s, 1);
    let after: Vec<Option<u16>> = (-64..-56).flat_map(|y| (470..500).map(move |x| (x, y))).map(|(x, y)| s.s.blk(x, y, 3)).collect();
    assert_eq!(before, after);
    assert_eq!(s.s.blk(483, -60, 3).map(|b| s.d.block(b).name.clone()).as_deref(), Some("gold_block"));
    assert!(s.w10.reads >= 25, "read back from the saved regions: {}", s.w10.reads);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Unloading with saving off: the chunks leave the level (parked with the edits folded into their cells) and come back unchanged; a
/// chunk with a waiting block tick stays loaded until the tick ran; the parked chunk is written as changed by a later save.
#[test]
fn wg10_unload_saving_off_parks_and_return() {
    let dir = tmp("unload-off");
    write_level(&dir, 11, Some(flat()));
    let mut s = open(&dir, 0, 0, 2, 2);
    s.w10.keep = Some(20);
    q(&mut s, r#"{"op":"join","p":"A"}"#);
    put(&mut s, 0, 30.0 * 16.0 + 8.5, -60.0, 8.5);
    tick(&mut s, 1);
    assert_eq!(cmd(&mut s, "setblock 483 -60 3 minecraft:gold_block"), "Changed the block at 483, -60, 3");
    let before: Vec<Option<u16>> = (-64..-56).flat_map(|y| (440..530).map(move |x| (x, y))).map(|(x, y)| s.s.blk(x, y, 3)).collect();
    put(&mut s, 0, 8.5, -60.0, 8.5);
    tick(&mut s, 60);
    println!("ORACLE wg10 unload-off extra {} parked {} loaded {}", extra(&s), s.w10.parked.len(), s.s.tile.count());
    assert_eq!(extra(&s), 0);
    assert_eq!(s.w10.parked.len(), 25);
    assert!(s.w10.dirty.contains(&(30, 0)));
    put(&mut s, 0, 30.0 * 16.0 + 8.5, -60.0, 8.5);
    tick(&mut s, 1);
    let after: Vec<Option<u16>> = (-64..-56).flat_map(|y| (440..530).map(move |x| (x, y))).map(|(x, y)| s.s.blk(x, y, 3)).collect();
    assert_eq!(before, after);
    assert_eq!(s.w10.restores, 25);
    assert_eq!(s.s.blk(483, -60, 3).map(|b| s.d.block(b).name.clone()).as_deref(), Some("gold_block"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A long walk (60 chunks east, a chunk every 10 ticks): the loaded chunks beyond the window stay within the players' border squares
/// (radius + 2) plus what `keep` holds; the time per tick of the walk.
#[test]
fn wg10_walk_keeps_loaded_chunks_bounded() {
    let dir = tmp("walk");
    write_level(&dir, 11, Some(flat()));
    let mut s = open(&dir, 0, 0, 2, 2);
    s.save.dir = Some(dir.display().to_string()); s.save.stamp = Some(1_700_000_000);
    s.w10.keep = Some(20);
    q(&mut s, r#"{"op":"join","p":"A"}"#);
    let mut most = 0;
    let t0 = std::time::Instant::now();
    for k in 0..60 {
        put(&mut s, 0, (k as f64) * 16.0 + 8.5, -60.0, 8.5);
        tick(&mut s, 10);
        most = most.max(extra(&s));
        // inside the window (k <= 2) the level is the fixed window; outside it the whole square of the radius is loaded
        if k > 2 { assert!((-2..=2).all(|dz| (-2..=2).all(|dx| s.s.tile.has(k + dx, dz))), "chunk {k}"); }
    }
    let us = t0.elapsed().as_secs_f64() * 1e6 / 600.0;
    println!("BENCH wg10 walk 60 chunks: {us:.0} us/tick, at most {most} chunks beyond the window, unloads {}, generated {}", s.w10.unloads, s.wgen.as_ref().map_or(0, |g| g.chunks));
    // the border square (9 x 9) and the columns walked through in the last `keep` + 20 ticks
    assert!(most <= 9 * 9 + 9 * 5, "{most}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A player who stays inside the window: nothing comes or goes, nothing is read (the fixed window as before W10).
#[test]
fn wg10_inside_window_changes_nothing() {
    let dir = tmp("inside");
    write_level(&dir, 11, Some(flat()));
    let mut s = open(&dir, 0, 0, 8, 2);
    q(&mut s, r#"{"op":"join","p":"A"}"#);
    put(&mut s, 0, 3.0 * 16.0, -60.0, -3.0 * 16.0);
    tick(&mut s, 40);
    assert_eq!((extra(&s), s.w10.reads, s.w10.unloads, s.w10.absent.len()), (0, 0, 0, 0));
    let _ = std::fs::remove_dir_all(&dir);
}

//! Unit W11 tests: entities unload with their chunk and come back the same (saving on: through entities/r.x.z.mca; saving off: parked), an
//! entity that moved into a chunk that is not loaded does not tick and is stored, then loaded with the chunk; a generating level's view
//! loads over the window's edge while a level opened on a fully saved window stays that fixed set.
use crate::nbt::{comp, N};
use crate::serve::mob::Kind;
use crate::serve::tests::{cmd, d, put, q};
use crate::serve::Server;

fn tmp(tag: &str) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("wg11-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    let _ = std::fs::create_dir_all(&p);
    p
}
fn write_level(dir: &std::path::Path) {
    let l: Vec<N> = [("minecraft:bedrock", 1), ("minecraft:dirt", 2), ("minecraft:grass_block", 1)].iter().map(|(b, h)| comp(vec![("block", N::Str(b.to_string())), ("height", N::Int(*h))])).collect();
    let g = comp(vec![("type", N::Str("minecraft:flat".into())), ("settings", comp(vec![("layers", N::List(l)), ("biome", N::Str("minecraft:plains".into()))]))]);
    let w = vec![("seed", N::Long(11)), ("generate_features", N::Byte(1)), ("bonus_chest", N::Byte(0)),
        ("dimensions", comp(vec![("minecraft:overworld", comp(vec![("type", N::Str("minecraft:overworld".into())), ("generator", g)]))]))];
    let root = comp(vec![("Data", comp(vec![("WorldGenSettings", comp(w)), ("LevelName", N::Str("wg11".into()))]))]);
    std::fs::write(dir.join("level.dat"), crate::deflate::gzip(&crate::nbt::write(&root))).expect("level.dat");
}
fn open(dir: &std::path::Path, r: i32, gr: i32) -> Server {
    let mut s = crate::serve::open(d(), &dir.join("region").display().to_string(), "", 0, 0, r).expect("open");
    if let Some(g) = s.wgen.as_mut() { g.radius = Some(gr); g.per_tick = Some(usize::MAX); }
    s.w10.radius = Some(gr);
    s
}
fn tick(s: &mut Server, n: i64) { q(s, &format!(r#"{{"op":"tick","n":{}}}"#, n)); }
/// The state compared across an unload: kind, UUID, position, rotation, health, persistence, age.
fn mobs(s: &Server) -> Vec<(Kind, u128, [f64; 3], f32, f32, bool)> {
    let mut v: Vec<_> = s.ents.live().map(|m| (m.kind, m.uuid, m.pos, m.yaw, m.hp, m.persistent)).collect();
    v.sort_by_key(|m| m.1);
    v
}
/// The mobs beyond the window.
fn beyond(s: &Server) -> usize { s.ents.live().filter(|m| !s.s.tile.in_window((m.pos[0].floor() as i32) >> 4, (m.pos[2].floor() as i32) >> 4)).count() }
fn items(s: &Server) -> Vec<(String, u32, [f64; 3], i32, i32)> { s.s.fl.items.iter().filter(|e| e.n > 0).map(|e| (e.item.clone(), e.n, e.pos, e.age, e.delay)).collect() }
/// A world beyond the window (chunk 30, 0) with a cow (hurt to 7), a zombie (a despawning mob) and three diamonds on the ground; the
/// player then far away (no tick between: the state compared is the one at the unload).
fn scene(s: &mut Server) {
    q(s, r#"{"op":"join","p":"A"}"#);
    put(s, 0, 30.0 * 16.0 + 8.5, -60.0, 8.5);
    tick(s, 1);
    assert!(s.s.tile.has(30, 0) && !s.s.tile.in_window(30, 0));
    cmd(s, "summon minecraft:cow 483.5 -60 3.5");
    cmd(s, "summon minecraft:zombie 490.5 -60 5.5");
    let cow = s.ents.live().find(|m| m.kind == Kind::Cow).map(|m| m.id).expect("cow");
    if let Some(m) = s.ents.get_mut(cow) { m.hp = 7.0; }
    crate::fluid::spawn(&mut s.s, "diamond", 3, [485.25, -60.0, 6.75], [0.0; 3], 10);
    s.w10.keep = Some(1);
    put(s, 0, 8.5, -60.0, 8.5);
    s.now += 1;   // the next tick's unload (the test calls the pass alone)
}

/// Saving on: the cow, the zombie and the items leave the level with their chunk (written to entities/r.0.0.mca), and the chunk comes
/// back with them in the same state (the zombie not despawned by the unload, still not persistent).
#[test]
fn wg11_entities_unload_with_chunk_saving_on() {
    let dir = tmp("on");
    write_level(&dir);
    let mut s = open(&dir, 2, 2);
    s.save.dir = Some(dir.display().to_string()); s.save.stamp = Some(1_700_000_000);
    scene(&mut s);
    let (m0, i0) = (mobs(&s), items(&s));
    assert!(m0.len() >= 2 && i0.len() == 1);
    let n = s.w10_unload_pass();
    println!("ORACLE wg11 saving on: {n} chunks unloaded, {} entities with them, mobs left {}, items left {}", s.w10.ent_unloads, s.ents.live().count(), items(&s).len());
    assert_eq!(n, 25);
    assert!(beyond(&s) == 0 && items(&s).is_empty() && !s.s.tile.has(30, 0));
    let raw = crate::anvil_save::read_raw(&dir.join("entities/r.0.0.mca").display().to_string()).expect("entities");
    let tag = raw[30].as_ref().and_then(|r| crate::anvil_save::decompress(&r.0)).expect("chunk 30, 0 stored");
    let ids: Vec<String> = tag.get("Entities").map_or(vec![], |l| l.list().iter().map(|e| e.get("id").map_or(String::new(), |x| x.str().to_string())).collect());
    assert!(ids.contains(&"minecraft:cow".to_string()) && ids.contains(&"minecraft:item".to_string()), "{ids:?}");
    put(&mut s, 0, 30.0 * 16.0 + 8.5, -60.0, 8.5);
    s.w10_tick();
    assert!(s.s.tile.has(30, 0));
    let (m1, i1) = (mobs(&s), items(&s));
    println!("ORACLE wg11 saving on: back {}/{} mobs {}/{} items the same", m1.iter().filter(|m| m0.contains(m)).count(), m0.len(), i1.iter().filter(|i| i0.contains(i)).count(), i0.len());
    assert_eq!(m1, m0);
    assert_eq!(i1, i0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Saving off: the entities are parked with their chunk (their saved tags) and come back the same.
#[test]
fn wg11_entities_park_with_chunk_saving_off() {
    let dir = tmp("off");
    write_level(&dir);
    let mut s = open(&dir, 2, 2);
    scene(&mut s);
    let (m0, i0) = (mobs(&s), items(&s));
    let n = s.w10_unload_pass();
    let parked: usize = s.w10.parked.values().map(|p| p.ents.len()).sum();
    println!("ORACLE wg11 saving off: {n} chunks parked with {parked} entities");
    assert!(n == 25 && parked >= 3);
    assert!(beyond(&s) == 0 && items(&s).is_empty());
    put(&mut s, 0, 30.0 * 16.0 + 8.5, -60.0, 8.5);
    s.w10_tick();
    assert_eq!(s.w10.ent_restores, parked);
    assert_eq!(mobs(&s), m0);
    assert_eq!(items(&s), i0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A cow moved into a chunk that is not loaded (60, 0) does not tick (no move, no tick count); the next unload pass stores it (saving
/// on) and it leaves the level; a player going there has the chunk generated and the cow loaded with it.
#[test]
fn wg11_hidden_entity_does_not_tick_and_is_stored() {
    let dir = tmp("hidden");
    write_level(&dir);
    let mut s = open(&dir, 2, 2);
    s.save.dir = Some(dir.display().to_string()); s.save.stamp = Some(1_700_000_000);
    q(&mut s, r#"{"op":"join","p":"A"}"#);
    put(&mut s, 0, 30.0 * 16.0 + 8.5, -60.0, 8.5);
    tick(&mut s, 1);
    cmd(&mut s, "summon minecraft:cow 483.5 -60 3.5");
    let cow = s.ents.live().find(|m| m.kind == Kind::Cow).map(|m| m.id).expect("cow");
    let far = [60.0 * 16.0 + 8.5, -60.0, 8.5];
    if let Some(m) = s.ents.get_mut(cow) { m.pos = far; m.old = far; m.vel = [0.3, 0.0, 0.0]; }
    let (uuid, tc) = s.ents.get(cow).map(|m| (m.uuid, m.tick_count)).expect("cow");
    while (s.now + 1) % 20 != 0 { tick(&mut s, 1); }
    assert_eq!(s.ents.get(cow).map(|m| (m.pos, m.tick_count)), Some((far, tc)), "a hidden cow does not move or tick");
    tick(&mut s, 1);
    println!("ORACLE wg11 hidden: stored {:?}, cow in memory {}", s.w10.stored, s.ents.get(cow).is_some());
    assert!(s.ents.live().all(|m| m.uuid != uuid) && s.w10.stored.contains(&(60, 0)));
    put(&mut s, 0, far[0], -60.0, far[2]);
    tick(&mut s, 2);
    let back = s.ents.live().find(|m| m.uuid == uuid).map(|m| (m.kind, m.pos[0], m.pos[2]));
    println!("ORACLE wg11 hidden: back {back:?}");
    assert_eq!(back.map(|b| b.0), Some(Kind::Cow));
    assert!(s.w10.stored.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The view over the window's edge: a generating level (its window made by the generator) loads every chunk of the player's view from
/// inside the window; the same world saved and opened again on a window its region files hold entirely stays that fixed set.
#[test]
fn wg11_view_over_window_edge() {
    let dir = tmp("view");
    write_level(&dir);
    let mut s = open(&dir, 1, 2);
    s.save.dir = Some(dir.display().to_string()); s.save.stamp = Some(1_700_000_000);
    q(&mut s, r#"{"op":"join","p":"A"}"#);
    tick(&mut s, 1);
    let view: Vec<(i32, i32)> = (-2..=2).flat_map(|z| (-2..=2).map(move |x| (x, z))).collect();
    let n = view.iter().filter(|c| s.s.tile.has(c.0, c.1)).count();
    println!("ORACLE wg11 view generating: {n}/{} chunks of the view loaded from inside a 3 x 3 window (view {:?})", view.len(), s.w10.view);
    assert_eq!(n, view.len());
    assert_eq!(s.w10.view, Some(true));
    s.command("save-all flush");
    drop(s);
    let mut f = open(&dir, 1, 2);
    q(&mut f, r#"{"op":"join","p":"A"}"#);
    tick(&mut f, 5);
    println!("ORACLE wg11 view fixed: view {:?}, {} chunks beyond the window", f.w10.view, f.s.tile.extra.map.len());
    assert_eq!((f.w10.view, f.s.tile.extra.map.len()), (Some(false), 0));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A chunk of the light scene at (cx, cz): stone up to y 63 with a cave (air 50..56) under it, a stone roof at y 70 over half of the
/// chunk (sky light goes in sideways under it), glowstone in the cave and on the roof at the chunk's borders.
fn light_chunk(d: &crate::data::Data, cx: i32, cz: i32) -> crate::tile::Chunk {
    use crate::tile::{Section, MINY, SECS};
    let (stone, glow) = (d.bid("stone"), d.bid("glowstone"));
    let mut v = vec![0u16; 4096 * SECS];
    for y in MINY..MINY + 384 { for z in 0..16 { for x in 0..16 {
        let wx = cx * 16 + x;
        let mut b = if y < 64 && !(50..56).contains(&y) { stone } else { 0 };
        if y == 70 && (wx + cz).rem_euclid(3) != 0 && z < 9 { b = stone; }
        if (y == 52 || y == 71) && (x == 0 || x == 15 || z == 0 || z == 15) && (x + z + y) % 5 == 0 { b = glow; }
        v[((y - MINY) as usize) * 256 + (z * 16 + x) as usize] = b;
    } } }
    crate::tile::Chunk { secs: (0..SECS).map(|si| Section::from_blocks(&v[si * 4096..(si + 1) * 4096])).collect() }
}
/// The block and sky light of the cells of chunks -1..1, y 40..80.
fn light_of(s: &crate::sim::Sim) -> Vec<(i32, i32)> {
    let mut v = vec![];
    for y in 40..80 { for z in -16..32 { for x in -16..32 { v.push((s.rt.light.block_value([x, y, z]), s.rt.light.sky_value([x, y, z]))); } } }
    v
}
fn light_sim(w: i32, present: &[(i32, i32)]) -> crate::sim::Sim {
    let d = d();
    let (x0, n) = (-(w / 2), w * w);
    let chunks = (0..n).map(|i| { let (cx, cz) = (x0 + i % w, x0 + i / w); if present.contains(&(cx, cz)) { Some(light_chunk(&d, cx, cz)) } else { None } }).collect();
    let tile = std::rc::Rc::new(crate::tile::Tile { extra: Default::default(), name: "l".into(), site: [0, 64, 0], cx0: x0, cz0: x0, w, h: w, chunks });
    let mut s = crate::sim::Sim::new(d, tile, 1);
    crate::light::run(&mut s);
    s
}

/// Light across the border of chunks that come in one by one (in the window, and beyond it as extra chunks, one of them unloaded and
/// loaded again) equals the light engine run over the whole 3 x 3 at once.
#[test]
fn wg11_light_across_loading_chunk_borders() {
    let all: Vec<(i32, i32)> = (-1..=1).flat_map(|z| (-1..=1).map(move |x| (x, z))).collect();
    let whole = light_of(&light_sim(3, &all));
    let lit = whole.iter().filter(|v| v.0 > 0).count();
    // the window's chunks one by one, in an order that lights each before some of its neighbours
    let mut a = light_sim(3, &[(0, 0)]);
    for &c in &[(1, 0), (-1, -1), (0, 1), (1, 1), (-1, 0), (0, -1), (1, -1), (-1, 1)] {
        let ch = light_chunk(&a.d, c.0, c.1);
        std::rc::Rc::make_mut(&mut a.tile).put(c.0, c.1, ch);
        crate::light::add_chunk(&mut a, c.0, c.1);
    }
    let la = light_of(&a);
    // beyond a 1 x 1 window: the eight as extra chunks, then (1, 0) unloaded and loaded again
    let mut b = light_sim(1, &[(0, 0)]);
    for &c in &[(-1, 1), (1, 1), (0, -1), (1, 0), (-1, -1), (0, 1), (-1, 0), (1, -1)] {
        let ch = light_chunk(&b.d, c.0, c.1);
        std::rc::Rc::make_mut(&mut b.tile).put(c.0, c.1, ch);
        crate::light::add_chunk(&mut b, c.0, c.1);
    }
    let ch = std::rc::Rc::make_mut(&mut b.tile).take(1, 0).expect("taken");
    crate::light::remove_chunk(&mut b, 1, 0);
    std::rc::Rc::make_mut(&mut b.tile).put(1, 0, ch);
    crate::light::add_chunk(&mut b, 1, 0);
    let lb = light_of(&b);
    let (ea, eb) = (la.iter().zip(&whole).filter(|(x, y)| x == y).count(), lb.iter().zip(&whole).filter(|(x, y)| x == y).count());
    println!("ORACLE wg11 light window {ea}/{n} extra {eb}/{n} cells equal to the whole area lit at once ({lit} block-lit cells)", n = whole.len());
    assert!(lit > 1000);
    assert_eq!((ea, eb), (whole.len(), whole.len()));
}

/// The unload delay of vanilla's player ticket: a chunk beyond the window leaves the level the tick after the player's view (radius + 2)
/// left it, not after a fixed delay.
#[test]
fn wg11_unload_the_tick_after_the_view_leaves() {
    let dir = tmp("delay");
    write_level(&dir);
    let mut s = open(&dir, 2, 2);
    q(&mut s, r#"{"op":"join","p":"A"}"#);
    put(&mut s, 0, 30.0 * 16.0 + 8.5, -60.0, 8.5);
    tick(&mut s, 3);
    assert!(s.s.tile.has(30, 0) && s.w10.keep.is_none());
    put(&mut s, 0, 60.0 * 16.0 + 8.5, -60.0, 8.5);
    tick(&mut s, 1);
    println!("ORACLE wg11 delay: one tick after leaving, chunk 30,0 loaded {}, 60,0 loaded {}, parked {}", s.s.tile.has(30, 0), s.s.tile.has(60, 0), s.w10.parked.len());
    assert!(!s.s.tile.has(30, 0) && s.s.tile.has(60, 0) && s.w10.parked.contains_key(&(30, 0)));
    let _ = std::fs::remove_dir_all(&dir);
}
